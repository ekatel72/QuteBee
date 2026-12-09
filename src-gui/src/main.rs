mod async_dialog;
mod cli;
mod color_map;
mod config;
mod cpal_audio;
mod disk_creator;
mod egui_console;
mod emulator;
mod keymap;
mod settings_ui;
mod soft_keyboard;

use crate::async_dialog::PendingFileDialog;
use crate::cli::CliOptions;
use crate::color_map::{RESTART_REQUIRED_WARNING, STATUS_ERROR};
use crate::config::{ConfigStore, EditableConfig};
use crate::disk_creator::{CreatedDiskOutcome, DiskCreatorDialog, PostCreateMount};
use crate::egui_console::{EguiConsole, MenuAction};
use crate::emulator::{EmuStatusSnapshot, EmulatorRunner, LiveSettingsUpdate};
use crate::settings_ui::{SettingsUiState, FDD_DIALOG_EXTENSIONS};
use crate::soft_keyboard::SoftKeyboardState;
use eframe::egui;
use qutebee_core::emu_api::{load_sf2_file, LoadedSoundFont, ResetKind};
use qutebee_core::speed_control::clamp_clock_mhz;
use qutebee_core::sync_state::EmuInputEvent;
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

const APP_NAME: &str = "QuteBee";
const APP_ICON_ICNS: &[u8] = include_bytes!("../../assets/qutebee.icns");
const APP_ICON_PREFERRED_TYPES: &[icns::IconType] = &[
    icns::IconType::RGBA32_256x256,
    icns::IconType::RGBA32_512x512,
    icns::IconType::RGBA32_128x128,
    icns::IconType::RGBA32_32x32,
];
const EXIT_FAILURE: i32 = 1;
const EXIT_USAGE: i32 = 2;
const INITIAL_WINDOW_SIZE: [f32; 2] = [720.0, 520.0];
const MIN_WINDOW_SIZE: [f32; 2] = [320.0, 200.0];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppMode {
    Launcher,
    Running,
}

/// Pending FDD hot-swap request: (drive index, image path, image bytes, write-protected).
type PendingFddSwap = (usize, Option<PathBuf>, Option<Vec<u8>>, bool);
type Sf2LoadResult = Result<(PathBuf, LoadedSoundFont), String>;

struct QuteBeeApp {
    mode: AppMode,
    console: EguiConsole,
    runner: Option<EmulatorRunner>,
    config_path: PathBuf,
    config_existed: bool,
    initial_config: EditableConfig,
    current_config: EditableConfig,
    running_config: EditableConfig,
    settings_ui: SettingsUiState,
    settings_open: bool,
    settings_draft: EditableConfig,
    settings_error: Option<String>,
    launcher_error: Option<String>,
    show_exit_confirm: bool,
    exit_save_error: Option<String>,
    allow_close: bool,
    pending_autostart: bool,
    last_synced_fdd_paths: [Option<PathBuf>; 2],
    last_synced_fdd_wp: [bool; 2],
    last_synced_dipsw: [u8; 3],
    last_synced_memsw: [u8; 8],
    soft_keyboard: SoftKeyboardState,
    pending_soft_events: Vec<EmuInputEvent>,
    pending_fdd_dialog: PendingFileDialog<usize>,
    pending_sf2_load: Option<mpsc::Receiver<Sf2LoadResult>>,
    disk_creator: DiskCreatorDialog,
}

impl QuteBeeApp {
    fn new(store: ConfigStore, autostart: bool) -> Self {
        let normalized = store.config.normalized();
        let mut console = EguiConsole::new();
        console.set_mouse_sensitivity(normalized.ui.mouse_sensitivity);
        console.set_keymap(normalized.effective_keymap(&store.config_path));

        let launcher_error = if !store.config_existed {
            Some(format!(
                "No existing config.toml found. Select your PC-98 ROM files and click Start \
                 (will save to {}).",
                store.config_path.display()
            ))
        } else {
            None
        };

        Self {
            mode: AppMode::Launcher,
            console,
            runner: None,
            config_path: store.config_path,
            config_existed: store.config_existed,
            initial_config: normalized.clone(),
            current_config: normalized.clone(),
            running_config: normalized.clone(),
            settings_ui: SettingsUiState::default(),
            settings_open: false,
            settings_draft: normalized.clone(),
            settings_error: None,
            launcher_error,
            show_exit_confirm: false,
            exit_save_error: None,
            allow_close: false,
            pending_autostart: autostart,
            last_synced_fdd_paths: [None, None],
            last_synced_fdd_wp: [
                normalized.machine.pc98.fd0_write_protect,
                normalized.machine.pc98.fd1_write_protect,
            ],
            last_synced_dipsw: normalized.machine.pc98.dipsw,
            last_synced_memsw: normalized.machine.pc98.memsw,
            soft_keyboard: SoftKeyboardState::new(),
            pending_soft_events: Vec::new(),
            pending_fdd_dialog: PendingFileDialog::new(),
            pending_sf2_load: None,
            disk_creator: DiskCreatorDialog::new(),
        }
    }

    fn is_config_dirty(&self) -> bool {
        self.current_config.differs_from(&self.initial_config)
    }

    fn save_config_now(&mut self) -> Result<(), String> {
        let normalized = self.current_config.normalized();
        ConfigStore::save_atomic(&self.config_path, &normalized).map_err(|e| format!("{e:#}"))?;
        self.current_config = normalized.clone();
        self.initial_config = normalized;
        self.config_existed = true;
        Ok(())
    }

    fn start_emulator(&mut self, ctx: &egui::Context) -> Result<(), String> {
        let normalized = self.current_config.normalized();
        let machine_config =
            ConfigStore::materialize_machine_config(&self.config_path, &normalized)
                .map_err(|e| format!("{e:#}"))?;
        let runner = EmulatorRunner::start_with_config(machine_config, ctx.clone())
            .map_err(|e| format!("{e:#}"))?;

        let status = runner.status_snapshot();
        self.last_synced_fdd_paths = [status.fdd[0].path.clone(), status.fdd[1].path.clone()];
        self.last_synced_fdd_wp = [status.fdd[0].write_protected, status.fdd[1].write_protected];
        self.last_synced_dipsw = status.dipsw;
        self.last_synced_memsw = status.memsw;

        self.current_config = normalized.clone();
        self.running_config = normalized;
        self.console
            .set_mouse_sensitivity(self.current_config.ui.mouse_sensitivity);
        self.console
            .set_keymap(self.current_config.effective_keymap(&self.config_path));
        self.pending_soft_events.clear();
        self.runner = Some(runner);
        self.mode = AppMode::Running;
        self.settings_open = false;
        self.launcher_error = None;
        self.settings_error = None;
        Ok(())
    }

    fn restart_emulator(&mut self, ctx: &egui::Context) -> Result<(), String> {
        self.console.release_grab(ctx);
        self.pending_fdd_dialog.clear();
        self.pending_sf2_load = None;
        let ticks = self.console.ticks_ms();
        let _ = self.soft_keyboard.release_all(ticks, false);
        if let Some(mut old_runner) = self.runner.take() {
            old_runner.shutdown();
        }
        self.start_emulator(ctx)
    }

    fn sync_runtime_status(&mut self, status: &EmuStatusSnapshot) {
        // Sync FDD swap / eject done via menu bar into current_config.
        for drive in 0..2 {
            if status.fdd[drive].path != self.last_synced_fdd_paths[drive] {
                self.last_synced_fdd_paths[drive] = status.fdd[drive].path.clone();
                let entry = status.fdd[drive]
                    .path
                    .as_deref()
                    .map(|p| ConfigStore::path_to_config_string(&self.config_path, p));
                if drive == 0 {
                    self.current_config.machine.pc98.fd0 = entry;
                } else {
                    self.current_config.machine.pc98.fd1 = entry;
                }
            }
            if status.fdd[drive].write_protected != self.last_synced_fdd_wp[drive] {
                self.last_synced_fdd_wp[drive] = status.fdd[drive].write_protected;
                if drive == 0 {
                    self.current_config.machine.pc98.fd0_write_protect =
                        status.fdd[drive].write_protected;
                } else {
                    self.current_config.machine.pc98.fd1_write_protect =
                        status.fdd[drive].write_protected;
                }
            }
        }

        // Sync guest-side software DIPSW / Memory Switch modifications (e.g. End/HELP BIOS menu).
        if status.dipsw != self.last_synced_dipsw {
            self.last_synced_dipsw = status.dipsw;
            self.current_config.machine.pc98.dipsw = status.dipsw;
        }
        if status.memsw != self.last_synced_memsw {
            self.last_synced_memsw = status.memsw;
            self.current_config.machine.pc98.memsw = status.memsw;
        }
    }

    fn apply_draft_live(&mut self) -> Result<(), String> {
        let draft = self.settings_draft.normalized();
        let prev_fd = [
            (
                self.current_config.machine.pc98.fd0.clone(),
                self.current_config.machine.pc98.fd0_write_protect,
            ),
            (
                self.current_config.machine.pc98.fd1.clone(),
                self.current_config.machine.pc98.fd1_write_protect,
            ),
        ];
        let next_fd = [
            (
                draft.machine.pc98.fd0.clone(),
                draft.machine.pc98.fd0_write_protect,
            ),
            (
                draft.machine.pc98.fd1.clone(),
                draft.machine.pc98.fd1_write_protect,
            ),
        ];

        // Hot-swap FDD0/FDD1 or update write-protect if edited in the running Settings window.
        let mut pending_swaps: Vec<PendingFddSwap> = Vec::new();
        let mut pending_wp: Vec<(usize, bool)> = Vec::new();
        for drive in 0..2 {
            let (prev_path, prev_wp) = &prev_fd[drive];
            let (next_path, next_wp) = &next_fd[drive];
            if prev_path != next_path {
                match next_path {
                    Some(entry) => {
                        let path = ConfigStore::resolve_entry_path(&self.config_path, entry);
                        let data = fs::read(&path)
                            .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
                        let readonly = fs::metadata(&path)
                            .map(|m| m.permissions().readonly())
                            .unwrap_or(false);
                        pending_swaps.push((drive, Some(path), Some(data), *next_wp || readonly));
                    }
                    None => {
                        pending_swaps.push((drive, None, None, false));
                    }
                }
            } else if next_path.is_some() && prev_wp != next_wp {
                pending_wp.push((drive, *next_wp));
            }
        }

        if let Some(runner) = self.runner.as_mut() {
            for (drive, path, data, wp) in pending_swaps {
                match (path, data) {
                    (Some(p), Some(d)) => {
                        self.last_synced_fdd_paths[drive] = Some(p.clone());
                        self.last_synced_fdd_wp[drive] = wp;
                        runner.insert_floppy(drive, p, d, wp);
                    }
                    _ => {
                        self.last_synced_fdd_paths[drive] = None;
                        self.last_synced_fdd_wp[drive] = false;
                        runner.eject_floppy(drive);
                    }
                }
            }
            for (drive, wp) in pending_wp {
                self.last_synced_fdd_wp[drive] = wp;
                runner.set_floppy_write_protect(drive, wp);
            }

            self.last_synced_dipsw = draft.machine.pc98.dipsw;
            self.last_synced_memsw = draft.machine.pc98.memsw;
            runner.apply_live_settings(LiveSettingsUpdate {
                clock_mhz: draft.machine.clock_mhz,
                dipsw: draft.machine.pc98.dipsw,
                memsw: draft.machine.pc98.memsw,
                volume: draft.machine.pc98.volume,
                io_wait_enabled: draft.machine.pc98.io_wait_enabled,
            });

            // Hot-swap MIDI SoundFont (.sf2) without restarting the emulator.
            if draft.machine.pc98.enable_mpu98ii
                && draft.machine.pc98.midi_sf2 != self.current_config.machine.pc98.midi_sf2
            {
                self.pending_sf2_load = None;
                match draft.machine.pc98.midi_sf2.as_deref() {
                    Some(entry) => {
                        let path = ConfigStore::resolve_entry_path(&self.config_path, entry);
                        let (tx, rx) = mpsc::channel::<Sf2LoadResult>();
                        self.pending_sf2_load = Some(rx);
                        let load_path = path.clone();
                        if let Err(err) = thread::Builder::new()
                            .name("qutebee-sf2-load".to_string())
                            .spawn(move || {
                                let res = load_sf2_file(&load_path).map(|sf| (load_path, sf));
                                let _ = tx.send(res);
                            })
                        {
                            self.pending_sf2_load = None;
                            runner.set_last_error(format!(
                                "Failed to spawn SoundFont loader thread: {err}"
                            ));
                        }
                    }
                    None => {
                        runner.set_soundfont(None);
                    }
                }
            }
        }

        self.console
            .set_mouse_sensitivity(draft.ui.mouse_sensitivity);
        self.console
            .set_keymap(draft.effective_keymap(&self.config_path));
        self.current_config = draft;
        Ok(())
    }

    fn handle_menu_action(&mut self, ctx: &egui::Context, action: MenuAction) {
        match action {
            MenuAction::OpenSettings => {
                self.console.release_grab(ctx);
                self.settings_draft = self.current_config.clone();
                self.settings_ui.reset_transient_state();
                self.settings_error = None;
                self.settings_open = true;
            }
            MenuAction::OpenCreateDiskDialog => {
                self.console.release_grab(ctx);
                self.disk_creator.open_dialog();
            }
            MenuAction::SaveConfig => {
                if let Err(err) = self.save_config_now() {
                    if let Some(runner) = self.runner.as_ref() {
                        runner.set_last_error(format!("Failed to save config: {err}"));
                    }
                }
            }
            MenuAction::ResetSoft => {
                if let Some(runner) = self.runner.as_mut() {
                    self.pending_soft_events.clear();
                    let held_keys = self.soft_keyboard.locked_scan_codes_for_reset();
                    runner.reset_with_held_keys(ResetKind::Soft, held_keys);
                }
            }
            MenuAction::ResetHard => {
                if let Some(runner) = self.runner.as_mut() {
                    self.pending_soft_events.clear();
                    let held_keys = self.soft_keyboard.locked_scan_codes_for_reset();
                    runner.reset_with_held_keys(ResetKind::Hard, held_keys);
                }
            }
            MenuAction::SetClockMhz(mhz) => {
                let clamped = clamp_clock_mhz(mhz);
                self.current_config.machine.clock_mhz = clamped;
                if let Some(runner) = self.runner.as_mut() {
                    runner.apply_live_settings(LiveSettingsUpdate {
                        clock_mhz: clamped,
                        dipsw: self.current_config.machine.pc98.dipsw,
                        memsw: self.current_config.machine.pc98.memsw,
                        volume: self.current_config.machine.pc98.volume,
                        io_wait_enabled: self.current_config.machine.pc98.io_wait_enabled,
                    });
                }
            }
            MenuAction::Exit => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            MenuAction::OpenFloppy(drive) => self.open_floppy_dialog(ctx, drive),
            MenuAction::EjectFloppy(drive) => {
                if let Some(runner) = self.runner.as_ref() {
                    runner.eject_floppy(drive);
                }
            }
            MenuAction::ToggleWriteProtect { drive, protected } => {
                if drive == 0 {
                    self.current_config.machine.pc98.fd0_write_protect = protected;
                } else if drive == 1 {
                    self.current_config.machine.pc98.fd1_write_protect = protected;
                }
                if drive < 2 {
                    self.last_synced_fdd_wp[drive] = protected;
                }
                if let Some(runner) = self.runner.as_ref() {
                    runner.set_floppy_write_protect(drive, protected);
                }
            }
            MenuAction::FlushFloppies => {
                if let Some(runner) = self.runner.as_ref() {
                    runner.flush_floppies();
                }
            }
            MenuAction::DismissError => {
                if let Some(runner) = self.runner.as_ref() {
                    runner.clear_last_error();
                }
            }
            MenuAction::ToggleSoftwareKeyboard => {
                self.console.release_grab(ctx);
                let ticks = self.console.ticks_ms();
                let released = self.soft_keyboard.toggle_open(ticks);
                self.pending_soft_events.extend(released);
            }
        }
    }

    fn open_floppy_dialog(&mut self, ctx: &egui::Context, drive: usize) {
        let Some(runner) = self.runner.as_ref() else {
            return;
        };
        if self.pending_fdd_dialog.is_open() {
            return;
        }
        self.console.release_grab(ctx);

        let status = runner.status_snapshot();
        let initial_dir: Option<PathBuf> = status
            .fdd
            .get(drive)
            .and_then(|d| d.path.as_ref())
            .or_else(|| status.fdd.iter().find_map(|d| d.path.as_ref()))
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf());

        let mut dialog = rfd::AsyncFileDialog::new()
            .set_title(format!(
                "Open FDD{} ({}:) Image",
                drive + 1,
                if drive == 0 { 'A' } else { 'B' }
            ))
            .add_filter("PC-98 Floppy Images", FDD_DIALOG_EXTENSIONS)
            .add_filter("All Files", &["*"]);
        if let Some(dir) = initial_dir {
            if dir.is_dir() {
                dialog = dialog.set_directory(dir);
            }
        }

        self.pending_fdd_dialog.start_pick(ctx, drive, dialog);
    }

    fn finish_open_floppy(&self, drive: usize, path: PathBuf) {
        let Some(runner) = self.runner.as_ref() else {
            return;
        };
        let readonly = fs::metadata(&path)
            .map(|m| m.permissions().readonly())
            .unwrap_or(false);
        match fs::read(&path) {
            Ok(data) => {
                runner.insert_floppy(drive, path, data, readonly);
            }
            Err(e) => {
                let msg = format!("Failed to read {}: {e}", path.display());
                log::error!("{msg}");
                runner.set_last_error(msg);
            }
        }
    }

    fn apply_created_disk(&mut self, outcome: CreatedDiskOutcome) {
        log::info!(
            "Applying newly created {} image ({}) with target {:?}",
            outcome.kind.label(),
            outcome.path.display(),
            outcome.mount
        );
        let rel = ConfigStore::path_to_config_string(&self.config_path, &outcome.path);
        match outcome.mount {
            PostCreateMount::None => {}
            PostCreateMount::Fdd(drive) => {
                if self.mode == AppMode::Running {
                    self.finish_open_floppy(drive, outcome.path.clone());
                } else {
                    if drive == 0 {
                        self.current_config.machine.pc98.fd0 = Some(rel.clone());
                        self.current_config.machine.pc98.fd0_write_protect = false;
                    } else if drive == 1 {
                        self.current_config.machine.pc98.fd1 = Some(rel.clone());
                        self.current_config.machine.pc98.fd1_write_protect = false;
                    }
                }
                if self.settings_open {
                    if drive == 0 {
                        self.settings_draft.machine.pc98.fd0 = Some(rel);
                        self.settings_draft.machine.pc98.fd0_write_protect = false;
                    } else if drive == 1 {
                        self.settings_draft.machine.pc98.fd1 = Some(rel);
                        self.settings_draft.machine.pc98.fd1_write_protect = false;
                    }
                }
            }
            PostCreateMount::Hdd(unit) => {
                if unit == 0 {
                    self.current_config.machine.pc98.hd0 = Some(rel.clone());
                } else if unit == 1 {
                    self.current_config.machine.pc98.hd1 = Some(rel.clone());
                }
                if self.settings_open {
                    if unit == 0 {
                        self.settings_draft.machine.pc98.hd0 = Some(rel);
                    } else if unit == 1 {
                        self.settings_draft.machine.pc98.hd1 = Some(rel);
                    }
                }
            }
        }
    }

    fn draw_launcher_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let dirty = self.is_config_dirty();
        self.console.set_launcher_title(&ctx, dirty);

        egui::Panel::top("launcher_header").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading("QuteBee — PC-9801VX21 Settings");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.small(format!("Config: {}", self.config_path.display()));
                });
            });
            ui.add_space(4.0);
        });

        egui::Panel::bottom("launcher_footer").show(ui, |ui| {
            ui.add_space(4.0);
            if let Some(ref err) = self.launcher_error {
                ui.colored_label(STATUS_ERROR, err);
                ui.add_space(4.0);
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        dirty || !self.config_existed,
                        egui::Button::new("Save Config"),
                    )
                    .clicked()
                {
                    match self.save_config_now() {
                        Ok(()) => self.launcher_error = None,
                        Err(e) => self.launcher_error = Some(format!("Save failed: {e}")),
                    }
                }
                if ui.add_enabled(dirty, egui::Button::new("Revert")).clicked() {
                    self.current_config = self.initial_config.clone();
                    self.launcher_error = None;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let start_btn =
                        egui::Button::new(egui::RichText::new("  Start Emulator  ").strong());
                    if ui.add(start_btn).clicked() {
                        if let Err(e) = self.start_emulator(&ctx) {
                            self.launcher_error = Some(e);
                        }
                    }
                    if ui.button("Exit").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            });
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(ui, |ui| {
            self.settings_ui
                .show(ui, &self.config_path, &mut self.current_config, false);
        });
        if self.settings_ui.take_create_disk_request() {
            self.disk_creator.open_dialog();
        }
    }

    fn draw_running_settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = self.settings_open;
        let mut do_apply = false;
        let mut do_apply_restart = false;
        let mut do_cancel = false;

        egui::Window::new("Settings")
            .open(&mut open)
            .default_size([560.0, 420.0])
            .min_size([480.0, 280.0])
            .resizable(true)
            .collapsible(false)
            .show(ctx, |ui| {
                self.settings_ui
                    .show(ui, &self.config_path, &mut self.settings_draft, true);

                ui.separator();
                let needs_restart = self
                    .settings_draft
                    .requires_restart_vs(&self.running_config);
                if needs_restart {
                    ui.colored_label(
                        RESTART_REQUIRED_WARNING,
                        "Some modified settings require restarting the emulator to take effect.",
                    );
                }
                if let Some(ref err) = self.settings_error {
                    ui.colored_label(STATUS_ERROR, err);
                }

                ui.horizontal(|ui| {
                    let apply_resp = ui
                        .add_enabled(!needs_restart, egui::Button::new("Apply"))
                        .on_disabled_hover_text(
                            "Some modified settings require restarting the emulator. Use 'Apply & Restart'.",
                        );
                    if apply_resp.clicked() {
                        do_apply = true;
                    }
                    let restart_label = if needs_restart {
                        egui::RichText::new("Apply & Restart").strong()
                    } else {
                        egui::RichText::new("Apply & Restart")
                    };
                    if ui.button(restart_label).clicked() {
                        do_apply_restart = true;
                    }
                    if ui.button("Cancel").clicked() {
                        do_cancel = true;
                    }
                });
            });
        if self.settings_ui.take_create_disk_request() {
            self.disk_creator.open_dialog();
        }

        self.settings_open = open;
        if !self.settings_open {
            self.settings_ui.reset_transient_state();
        }

        if do_cancel {
            self.settings_open = false;
            self.settings_error = None;
        } else if do_apply {
            match self.apply_draft_live() {
                Ok(()) => {
                    self.settings_error = None;
                    self.settings_open = false;
                }
                Err(e) => self.settings_error = Some(e),
            }
        } else if do_apply_restart {
            self.current_config = self.settings_draft.normalized();
            match self.restart_emulator(ctx) {
                Ok(()) => {
                    self.settings_error = None;
                    self.settings_open = false;
                }
                Err(e) => self.settings_error = Some(e),
            }
        }
    }

    fn draw_exit_confirm_modal(&mut self, ctx: &egui::Context) {
        if !self.show_exit_confirm {
            return;
        }

        let summary = self.current_config.change_summary(&self.initial_config);
        let modal = egui::Modal::new(egui::Id::unique("exit_confirm_modal")).show(ctx, |ui| {
            ui.set_min_width(360.0);
            ui.heading("Save configuration changes?");
            ui.add_space(6.0);
            ui.label("The following settings were modified during this session:");
            ui.add_space(4.0);
            for item in &summary {
                ui.label(format!("  • {item}"));
            }
            ui.add_space(6.0);
            ui.small(format!("Target file: {}", self.config_path.display()));

            if let Some(ref err) = self.exit_save_error {
                ui.add_space(4.0);
                ui.colored_label(STATUS_ERROR, err);
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui
                    .button(egui::RichText::new("Save & Exit").strong())
                    .clicked()
                {
                    match self.save_config_now() {
                        Ok(()) => {
                            self.exit_save_error = None;
                            self.show_exit_confirm = false;
                            self.allow_close = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        Err(e) => {
                            self.exit_save_error = Some(format!("Failed to save: {e}"));
                        }
                    }
                }
                if ui.button("Exit Without Saving").clicked() {
                    self.exit_save_error = None;
                    self.show_exit_confirm = false;
                    self.allow_close = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                if ui.button("Cancel").clicked() {
                    self.exit_save_error = None;
                    self.show_exit_confirm = false;
                }
            });
        });

        if modal.should_close() {
            self.exit_save_error = None;
            self.show_exit_confirm = false;
        }
    }
}

impl eframe::App for QuteBeeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        if self.pending_autostart {
            self.pending_autostart = false;
            if let Err(e) = self.start_emulator(&ctx) {
                self.launcher_error = Some(format!("Autostart failed: {e}"));
            }
        }

        // Intercept window close requests when unsaved config changes exist.
        let close_requested = ctx.input(|i| i.viewport().close_requested());
        if close_requested && !self.allow_close {
            if self.is_config_dirty() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.console.release_grab(&ctx);
                self.exit_save_error = None;
                self.show_exit_confirm = true;
            } else {
                self.allow_close = true;
            }
        }

        match self.mode {
            AppMode::Launcher => {
                self.draw_launcher_ui(ui);
            }
            AppMode::Running => {
                if let Some((drive, Some(path))) = self.pending_fdd_dialog.poll(&ctx) {
                    self.finish_open_floppy(drive, path);
                }
                if let Some(rx) = self.pending_sf2_load.as_ref() {
                    match rx.try_recv() {
                        Ok(Ok((path, loaded))) => {
                            self.pending_sf2_load = None;
                            log::info!("Hot-swapped MIDI SoundFont: {}", path.display());
                            if let Some(runner) = self.runner.as_ref() {
                                runner.set_soundfont(Some(loaded));
                            }
                        }
                        Ok(Err(err)) => {
                            self.pending_sf2_load = None;
                            log::error!("MIDI SoundFont hot-swap failed: {err}");
                            if let Some(runner) = self.runner.as_ref() {
                                runner.set_last_error(format!("MIDI SoundFont error: {err}"));
                            }
                        }
                        Err(mpsc::TryRecvError::Empty) => {
                            ctx.request_repaint_after(Duration::from_millis(50));
                        }
                        Err(mpsc::TryRecvError::Disconnected) => {
                            self.pending_sf2_load = None;
                        }
                    }
                }

                let ui_modal_active = self.settings_open
                    || self.show_exit_confirm
                    || self.pending_fdd_dialog.is_open()
                    || self.disk_creator.is_open();
                if ui_modal_active {
                    self.console.release_grab(&ctx);
                }

                let ticks_ms = self.console.ticks_ms();
                let soft_events = if !ui_modal_active {
                    self.soft_keyboard.draw(&ctx, ticks_ms)
                } else {
                    self.soft_keyboard
                        .poll_pending_releases(ticks_ms, Some(&ctx))
                };
                self.pending_soft_events.extend(soft_events);

                let mut status = EmuStatusSnapshot::default();
                let mut emu_quit = false;

                if let Some(runner) = self.runner.as_mut() {
                    if let Some(fb) = runner.poll_latest_frame(ticks_ms) {
                        self.console.update_framebuffer(&ctx, fb);
                    }
                    if !ui_modal_active {
                        let mut events = self.console.collect_events(&ctx);
                        events.append(&mut self.pending_soft_events);
                        runner.push_inputs(events, ticks_ms);
                    }
                    emu_quit = runner.quit_requested();
                    status = runner.status_snapshot();
                }

                self.sync_runtime_status(&status);

                if emu_quit {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }

                let dirty = self.is_config_dirty();
                self.console.update_title(&ctx, dirty);
                let actions =
                    self.console
                        .draw_top_bar(ui, &status, dirty, self.soft_keyboard.is_open());
                for action in actions {
                    self.handle_menu_action(&ctx, action);
                }

                self.console.draw_status_bar(ui, &status);

                egui::CentralPanel::default().show(ui, |ui| {
                    self.console.draw_screen(ui, !ui_modal_active);
                });

                self.draw_running_settings_window(&ctx);
            }
        }
        let default_disk_dir = ConfigStore::config_base_dir(&self.config_path);
        if let Some(outcome) =
            self.disk_creator
                .show(&ctx, &default_disk_dir, self.mode == AppMode::Running)
        {
            self.apply_created_disk(outcome);
        }

        self.draw_exit_confirm_modal(&ctx);
    }

    fn on_exit(&mut self) {
        self.pending_fdd_dialog.clear();
        self.disk_creator.clear_pending();
        if let Some(mut runner) = self.runner.take() {
            runner.shutdown();
        }
    }
}

fn load_app_icon() -> Option<egui::IconData> {
    let family = match icns::IconFamily::read(Cursor::new(APP_ICON_ICNS)) {
        Ok(family) => family,
        Err(e) => {
            log::warn!("Failed to parse embedded app icon: {e}");
            return None;
        }
    };
    let Some(image) = APP_ICON_PREFERRED_TYPES
        .iter()
        .find_map(|icon_type| family.get_icon_with_type(*icon_type).ok())
        .map(|image| image.convert_to(icns::PixelFormat::RGBA))
    else {
        log::warn!("Embedded app icon contains no usable icon type");
        return None;
    };
    Some(egui::IconData {
        width: image.width(),
        height: image.height(),
        rgba: image.into_data().into_vec(),
    })
}

fn main() {
    env_logger::init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if CliOptions::wants_help(&args) {
        println!("{}", CliOptions::usage());
        return;
    }
    let cli = match CliOptions::parse(&args) {
        Ok(opts) => opts,
        Err(e) => {
            eprintln!("Error: {e:#}");
            std::process::exit(EXIT_USAGE);
        }
    };

    let store = match ConfigStore::load(cli.config_path.as_deref()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Error: {e:#}");
            std::process::exit(EXIT_FAILURE);
        }
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_inner_size(INITIAL_WINDOW_SIZE)
        .with_min_inner_size(MIN_WINDOW_SIZE);
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        clipboard_shortcuts: false,
        ..Default::default()
    };

    let autostart = cli.autostart;
    if let Err(e) = eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |_cc| Ok(Box::new(QuteBeeApp::new(store, autostart)))),
    ) {
        eprintln!("Error: {e}");
        std::process::exit(EXIT_FAILURE);
    }
}
