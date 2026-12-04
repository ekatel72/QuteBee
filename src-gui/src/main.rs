mod cli;
mod config;
mod cpal_audio;
mod egui_console;
mod emulator;

use crate::cli::CliOptions;
use crate::egui_console::{EguiConsole, MenuAction};
use crate::emulator::EmulatorRunner;
use eframe::egui;
use qutebee_core::emu_api::ResetKind;
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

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
const INITIAL_WINDOW_SIZE: [f32; 2] = [680.0, 460.0];
const MIN_WINDOW_SIZE: [f32; 2] = [320.0, 200.0];

const FDD_DIALOG_EXTENSIONS: &[&str] = &[
    "fdi", "FDI", "d88", "D88", "hdm", "HDM", "img", "IMG", "bin", "BIN", "flp", "FLP",
];

struct QuteBeeApp {
    console: EguiConsole,
    runner: EmulatorRunner,
}

impl QuteBeeApp {
    fn new(runner: EmulatorRunner) -> Self {
        let mut console = EguiConsole::new();
        console.set_mouse_sensitivity(runner.mouse_sensitivity());
        Self { console, runner }
    }

    fn handle_menu_action(&mut self, ctx: &egui::Context, action: MenuAction) {
        match action {
            MenuAction::ResetSoft => self.runner.reset(ResetKind::Soft),
            MenuAction::ResetHard => self.runner.reset(ResetKind::Hard),
            MenuAction::Exit => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            MenuAction::OpenFloppy(drive) => self.open_floppy_dialog(drive),
            MenuAction::EjectFloppy(drive) => self.runner.eject_floppy(drive),
            MenuAction::ToggleWriteProtect { drive, protected } => {
                self.runner.set_floppy_write_protect(drive, protected);
            }
            MenuAction::FlushFloppies => self.runner.flush_floppies(),
            MenuAction::DismissError => self.runner.clear_last_error(),
        }
    }

    fn open_floppy_dialog(&self, drive: usize) {
        let status = self.runner.status_snapshot();
        let initial_dir: Option<PathBuf> = status
            .fdd
            .get(drive)
            .and_then(|d| d.path.as_ref())
            .or_else(|| status.fdd.iter().find_map(|d| d.path.as_ref()))
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf());

        let mut dialog = rfd::FileDialog::new()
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

        let Some(path) = dialog.pick_file() else {
            return;
        };
        let readonly = fs::metadata(&path)
            .map(|m| m.permissions().readonly())
            .unwrap_or(false);
        match fs::read(&path) {
            Ok(data) => {
                self.runner.insert_floppy(drive, path, data, readonly);
            }
            Err(e) => {
                let msg = format!("Failed to read {}: {e}", path.display());
                log::error!("{msg}");
                self.runner.set_last_error(msg);
            }
        }
    }
}

impl eframe::App for QuteBeeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ticks_ms = self.console.ticks_ms();

        if let Some(fb) = self.runner.poll_latest_frame(ticks_ms) {
            self.console.update_framebuffer(ui.ctx(), fb);
        }

        let events = self.console.collect_events(ui.ctx());
        self.runner.push_inputs(events, ticks_ms);
        if self.runner.quit_requested() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }

        self.console.update_title(ui.ctx());
        let status = self.runner.status_snapshot();
        let actions = self.console.draw_top_bar(ui, &status);
        for action in actions {
            self.handle_menu_action(ui.ctx(), action);
        }

        egui::CentralPanel::default().show(ui, |ui| {
            self.console.draw_screen(ui);
        });
    }

    fn on_exit(&mut self) {
        self.runner.shutdown();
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

    if let Err(e) = eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            let runner = EmulatorRunner::start(&cli, cc.egui_ctx.clone())?;
            Ok(Box::new(QuteBeeApp::new(runner)))
        }),
    ) {
        eprintln!("Error: {e}");
        std::process::exit(EXIT_FAILURE);
    }
}
