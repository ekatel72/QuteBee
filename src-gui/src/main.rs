use eframe::egui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("QuteBee")
            .with_inner_size([640.0, 400.0])
            .with_min_inner_size([320.0, 200.0]),
        ..Default::default()
    };

    eframe::run_native(
        "QuteBee",
        options,
        Box::new(|cc| Ok(Box::new(QuteBeeApp::new(cc)))),
    )
}

struct QuteBeeApp {
    click_count: u32,
}

impl QuteBeeApp {
    fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        Self { click_count: 0 }
    }
}

impl eframe::App for QuteBeeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("top_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("QuteBee (egui / eframe)");
                ui.separator();
                if ui.button("Quit").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Hello, QuteBee!");
            ui.label("PC-9801VX21 Emulator GUI prototype (640x400)");
            ui.add_space(12.0);

            if ui.button("Test Click").clicked() {
                self.click_count += 1;
            }
            ui.label(format!("Clicked: {}", self.click_count));
        });
    }
}