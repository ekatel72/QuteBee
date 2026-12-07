// SPDX-License-Identifier: GPL-2.0-or-later

use crate::async_dialog::PendingFileDialog;
use crate::color_map::{RESTART_REQUIRED_WARNING, STATUS_ERROR, STATUS_OK};
use eframe::egui;
use qutebee_core::emu_api::{create_raw_disk_image, DiskImageKind, DiskInitFill};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiskMediaCategory {
    Floppy,
    SasiHdd,
    IdeHdd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostCreateMount {
    None,
    Fdd(usize), // 0 = FDD1 (A:), 1 = FDD2 (B:)
    Hdd(usize), // 0 = HDD1 (SASI #0), 1 = HDD2 (SASI #1)
}

#[derive(Debug, Clone)]
pub struct CreatedDiskOutcome {
    pub path: PathBuf,
    pub kind: DiskImageKind,
    pub mount: PostCreateMount,
}

pub struct DiskCreatorDialog {
    open: bool,
    category: DiskMediaCategory,
    selected_fdd: DiskImageKind,
    selected_hdd: DiskImageKind,
    selected_ide_hdd: DiskImageKind,
    fill: DiskInitFill,
    mount_fdd: Option<usize>,
    mount_hdd: Option<usize>,
    status_msg: Option<(bool, String)>, // (is_error, text)
    pending_save: PendingFileDialog<(DiskImageKind, DiskInitFill, PostCreateMount)>,
}

impl Default for DiskCreatorDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl DiskCreatorDialog {
    pub fn new() -> Self {
        Self {
            open: false,
            category: DiskMediaCategory::Floppy,
            selected_fdd: DiskImageKind::Floppy2Hd125,
            selected_hdd: DiskImageKind::SasiHdd40Mb,
            selected_ide_hdd: DiskImageKind::IdeHdd128Mb,
            fill: DiskInitFill::FormatE5,
            mount_fdd: Some(0),
            mount_hdd: Some(0),
            status_msg: None,
            pending_save: PendingFileDialog::new(),
        }
    }

    pub fn open_dialog(&mut self) {
        self.open = true;
        self.status_msg = None;
    }

    pub fn is_open(&self) -> bool {
        self.open || self.pending_save.is_open()
    }

    pub fn clear_pending(&mut self) {
        self.pending_save.clear();
    }

    fn current_kind(&self) -> DiskImageKind {
        match self.category {
            DiskMediaCategory::Floppy => self.selected_fdd,
            DiskMediaCategory::SasiHdd => self.selected_hdd,
            DiskMediaCategory::IdeHdd => self.selected_ide_hdd,
        }
    }

    fn current_mount(&self) -> PostCreateMount {
        match self.category {
            DiskMediaCategory::Floppy => self
                .mount_fdd
                .map(PostCreateMount::Fdd)
                .unwrap_or(PostCreateMount::None),
            DiskMediaCategory::SasiHdd => self
                .mount_hdd
                .map(PostCreateMount::Hdd)
                .unwrap_or(PostCreateMount::None),
            DiskMediaCategory::IdeHdd => self
                .mount_hdd
                .map(PostCreateMount::Hdd)
                .unwrap_or(PostCreateMount::None),
        }
    }

    fn ensure_img_extension(path: PathBuf) -> PathBuf {
        let has_img_ext = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("img"));
        if has_img_ext {
            path
        } else {
            let mut os = path.into_os_string();
            os.push(".img");
            PathBuf::from(os)
        }
    }

    /// Draws the disk creation window and returns `Some(CreatedDiskOutcome)` when a new
    /// image has been created on disk.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        default_dir: &Path,
        is_running: bool,
    ) -> Option<CreatedDiskOutcome> {
        let mut outcome = None;
        if let Some(((kind, fill, mount), Some(raw_path))) = self.pending_save.poll(ctx) {
            let final_path = Self::ensure_img_extension(raw_path);
            match create_raw_disk_image(&final_path, kind, fill) {
                Ok(()) => {
                    log::info!(
                        "Created blank {} raw image: {}",
                        kind.label(),
                        final_path.display()
                    );
                    self.status_msg = Some((false, format!("Created: {}", final_path.display())));
                    self.open = false;
                    outcome = Some(CreatedDiskOutcome {
                        path: final_path,
                        kind,
                        mount,
                    });
                }
                Err(err) => {
                    log::error!("Failed to create disk image: {err:#}");
                    self.status_msg = Some((true, format!("Create failed: {err:#}")));
                }
            }
        }

        if !self.open {
            return outcome;
        }

        let mut window_open = self.open;
        let mut close_clicked = false;

        egui::Window::new("Create Blank Disk Image (*.img)")
            .open(&mut window_open)
            .resizable(false)
            .collapsible(false)
            .default_width(440.0)
            .show(ctx, |ui| {
                ui.label("Creates a raw sector image (*.img) for PC-9801.");
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.category,
                        DiskMediaCategory::Floppy,
                        "Floppy Disk (FDD)",
                    );
                    ui.selectable_value(
                        &mut self.category,
                        DiskMediaCategory::SasiHdd,
                        "Hard Disk (SASI HDD <=40MB)",
                    );
                    ui.selectable_value(
                        &mut self.category,
                        DiskMediaCategory::IdeHdd,
                        "IDE HDD (>40MB)",
                    );
                });
                ui.separator();

                match self.category {
                    DiskMediaCategory::Floppy => {
                        ui.label("Floppy capacity preset:");
                        for &preset in DiskImageKind::FLOPPY_PRESETS {
                            ui.radio_value(&mut self.selected_fdd, preset, preset.label());
                        }
                        ui.add_space(4.0);
                        ui.small(format!("Geometry: {}", self.selected_fdd.geometry_desc()));
                        ui.add_space(8.0);
                        ui.label("After creation:");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut self.mount_fdd, None, "Do not mount");
                            ui.radio_value(&mut self.mount_fdd, Some(0), "Mount to FDD1 (A:)");
                            ui.radio_value(&mut self.mount_fdd, Some(1), "Mount to FDD2 (B:)");
                        });
                    }
                    DiskMediaCategory::SasiHdd => {
                        ui.label("SASI HDD capacity preset (256B/sector):");
                        for &preset in DiskImageKind::SASI_HDD_PRESETS {
                            ui.radio_value(&mut self.selected_hdd, preset, preset.label());
                        }
                        ui.add_space(4.0);
                        ui.small(format!("Geometry: {}", self.selected_hdd.geometry_desc()));
                        ui.small("Note: Capacities over 40MB (IDE/SCSI 512B/sector) are reserved for a future phase.");
                        ui.add_space(8.0);
                        ui.label("After creation:");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut self.mount_hdd, None, "Do not assign");
                            ui.radio_value(&mut self.mount_hdd, Some(0), "Assign to HDD1 (SASI #0)");
                            ui.radio_value(&mut self.mount_hdd, Some(1), "Assign to HDD2 (SASI #1)");
                        });
                        if is_running && self.mount_hdd.is_some() {
                            ui.colored_label(
                                RESTART_REQUIRED_WARNING,
                                "HDD assignment updates configuration; restart the emulator to boot/detect the new HDD.",
                            );
                        }
                    }
                    DiskMediaCategory::IdeHdd => {
                        ui.label("IDE HDD capacity preset (512B/sector, >40MB):");
                        for &preset in DiskImageKind::IDE_HDD_PRESETS {
                            ui.radio_value(&mut self.selected_ide_hdd, preset, preset.label());
                        }
                        ui.add_space(4.0);
                        ui.small(format!(
                            "Geometry: {}",
                            self.selected_ide_hdd.geometry_desc()
                        ));
                        ui.small(
                            "Tip: '0x00 (Zero-filled)' initializes large images instantaneously.",
                        );
                        ui.add_space(8.0);
                        ui.label("After creation:");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut self.mount_hdd, None, "Do not assign");
                            ui.radio_value(&mut self.mount_hdd, Some(0), "Assign to HDD1 (#0)");
                            ui.radio_value(&mut self.mount_hdd, Some(1), "Assign to HDD2 (#1)");
                        });
                        if is_running && self.mount_hdd.is_some() {
                            ui.colored_label(
                                RESTART_REQUIRED_WARNING,
                                "HDD assignment updates configuration; restart the emulator to boot/detect the new HDD.",
                            );
                        }
                    }
                }

                ui.add_space(8.0);
                ui.separator();
                ui.label("Initial fill byte:");
                ui.horizontal(|ui| {
                    ui.radio_value(
                        &mut self.fill,
                        DiskInitFill::FormatE5,
                        DiskInitFill::FormatE5.label(),
                    );
                    ui.radio_value(
                        &mut self.fill,
                        DiskInitFill::Zero,
                        DiskInitFill::Zero.label(),
                    );
                });

                if let Some((is_err, ref msg)) = self.status_msg {
                    ui.add_space(6.0);
                    let color = if is_err {
                        STATUS_ERROR
                    } else {
                        STATUS_OK
                    };
                    ui.colored_label(color, msg);
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let create_btn = egui::Button::new(
                        egui::RichText::new("Create & Save As...").strong(),
                    );
                    if ui
                        .add_enabled(!self.pending_save.is_open(), create_btn)
                        .clicked()
                    {
                        let kind = self.current_kind();
                        let mount = self.current_mount();
                        let mut dialog = rfd::AsyncFileDialog::new()
                            .set_title(format!("Create {} Image (*.img)", kind.label()))
                            .set_file_name(kind.default_filename())
                            .add_filter("Raw Disk Image (*.img)", &["img", "IMG"]);
                        if default_dir.is_dir() {
                            dialog = dialog.set_directory(default_dir);
                        }
                        self.pending_save
                            .start_save(ctx, (kind, self.fill, mount), dialog);
                    }
                    if ui.button("Cancel").clicked() {
                        close_clicked = true;
                    }
                });
            });

        self.open = window_open && !close_clicked;
        outcome
    }
}
