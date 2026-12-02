mod cli;
mod config;
mod cpal_audio;
mod egui_console;
mod emulator;

use crate::cli::CliOptions;
use crate::egui_console::EguiConsole;
use crate::emulator::EmulatorRunner;
use eframe::egui;

const APP_NAME: &str = "QuteBee";
const EXIT_FAILURE: i32 = 1;
const EXIT_USAGE: i32 = 2;
const INITIAL_WINDOW_SIZE: [f32; 2] = [660.0, 450.0];
const MIN_WINDOW_SIZE: [f32; 2] = [320.0, 200.0];

struct QuteBeeApp {
    console: EguiConsole,
    runner: EmulatorRunner,
}

impl QuteBeeApp {
    fn new(runner: EmulatorRunner) -> Self {
        let mut console = EguiConsole::new();
        console.set_mouse_sensitivity(runner.mouse_sensitivity());
        console.set_pc98_mode(runner.is_pc98());
        Self { console, runner }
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
        self.console.draw_top_bar(ui);

        egui::CentralPanel::default().show(ui, |ui| {
            self.console.draw_screen(ui);
        });
    }

    fn on_exit(&mut self) {
        self.runner.shutdown();
    }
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

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            .with_inner_size(INITIAL_WINDOW_SIZE)
            .with_min_inner_size(MIN_WINDOW_SIZE),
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
