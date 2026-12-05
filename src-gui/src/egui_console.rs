// SPDX-License-Identifier: GPL-2.0-or-later

use crate::emulator::EmuStatusSnapshot;
use crate::settings_ui::CLOCK_PRESETS_MHZ;
use eframe::egui::{
    self, Color32, ColorImage, PointerButton, Pos2, Rect, TextureHandle, TextureOptions, Vec2,
};
use qutebee_core::emu_api::FddDriveStatus;
use qutebee_core::sync_state::{EmuInputEvent, EmuInputKind, FrameBuffer};
use qutebee_core::types::{PC98_CLOCK_MAX_MHZ, PC98_CLOCK_MIN_MHZ};
use std::time::Instant;

const TOP_BAR_ID: &str = "top_bar";
const SCREEN_TEXTURE_NAME: &str = "emu_screen";
const WAITING_MESSAGE: &str = "Waiting for video signal...";
const BASE_TITLE: &str = "QuteBee";
const FPS_WINDOW: usize = 30;
const MOUSE_REL_MIN: f32 = -128.0;
const MOUSE_REL_MAX: f32 = 127.0;
const DEFAULT_MOUSE_SENSITIVITY: f32 = 0.55;

#[derive(Debug, Clone, PartialEq)]
pub enum MenuAction {
    OpenSettings,
    SaveConfig,
    ResetSoft,
    ResetHard,
    SetClockMhz(f64),
    Exit,
    OpenFloppy(usize),
    EjectFloppy(usize),
    ToggleWriteProtect { drive: usize, protected: bool },
    FlushFloppies,
    DismissError,
}

fn convert_argb_to_rgba(fb: &FrameBuffer, dst: &mut [Color32]) {
    let width = fb.width as usize;
    let stride_words = (fb.stride / 4).max(width);
    for (y, dst_row) in dst.chunks_exact_mut(width).enumerate() {
        let src_row = &fb.pixels[y * stride_words..][..width];
        for (dst_px, &argb) in dst_row.iter_mut().zip(src_row) {
            *dst_px = Color32::from_rgb(
                ((argb >> 16) & 0xFF) as u8,
                ((argb >> 8) & 0xFF) as u8,
                (argb & 0xFF) as u8,
            );
        }
    }
}

pub struct EguiConsole {
    screen_texture: Option<TextureHandle>,
    screen_image: ColorImage,
    display_rect: Option<Rect>,
    start_instant: Instant,
    grabbed: bool,
    mouse_sensitivity: f32,
    fb_width: u32,
    fb_height: u32,
    frame_time_ms: [u64; FPS_WINDOW],
    frame_idx: usize,
    last_frame_ms: u64,
    fps: Option<f64>,
    base_title: String,
    last_title: String,
}

impl EguiConsole {
    pub fn new() -> EguiConsole {
        EguiConsole {
            screen_texture: None,
            screen_image: ColorImage::filled([1, 1], Color32::BLACK),
            display_rect: None,
            start_instant: Instant::now(),
            grabbed: false,
            mouse_sensitivity: DEFAULT_MOUSE_SENSITIVITY,
            fb_width: 0,
            fb_height: 0,
            frame_time_ms: [0; FPS_WINDOW],
            frame_idx: 0,
            last_frame_ms: 0,
            fps: None,
            base_title: BASE_TITLE.to_string(),
            last_title: String::new(),
        }
    }

    pub fn draw_top_bar(
        &self,
        ui: &mut egui::Ui,
        status: &EmuStatusSnapshot,
        config_dirty: bool,
    ) -> Vec<MenuAction> {
        let mut actions = Vec::new();
        egui::Panel::top(TOP_BAR_ID).show(ui, |ui| {
            ui.add_enabled_ui(!self.grabbed(), |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    ui.menu_button("File", |ui| {
                        let any_dirty = status.fdd.iter().any(|d| d.dirty);
                        if ui
                            .add_enabled(any_dirty, egui::Button::new("Save Disk Changes"))
                            .clicked()
                        {
                            actions.push(MenuAction::FlushFloppies);
                        }
                        if ui
                            .add_enabled(config_dirty, egui::Button::new("Save Config"))
                            .clicked()
                        {
                            actions.push(MenuAction::SaveConfig);
                        }
                        ui.separator();
                        if ui.button("Settings...").clicked() {
                            actions.push(MenuAction::OpenSettings);
                        }
                        ui.separator();
                        if ui.button("Exit").clicked() {
                            actions.push(MenuAction::Exit);
                        }
                    });

                    ui.menu_button("Emulate", |ui| {
                        if ui.button("Soft Reset").clicked() {
                            actions.push(MenuAction::ResetSoft);
                        }
                        if ui.button("Hard Reset").clicked() {
                            actions.push(MenuAction::ResetHard);
                        }
                        ui.separator();
                        ui.menu_button(format!("CPU Clock ({:.1} MHz)", status.clock_mhz), |ui| {
                            let mut clk = status
                                .clock_mhz
                                .clamp(PC98_CLOCK_MIN_MHZ, PC98_CLOCK_MAX_MHZ);
                            if ui
                                .add(
                                    egui::Slider::new(
                                        &mut clk,
                                        PC98_CLOCK_MIN_MHZ..=PC98_CLOCK_MAX_MHZ,
                                    )
                                    .logarithmic(true)
                                    .fixed_decimals(1)
                                    .suffix(" MHz"),
                                )
                                .changed()
                            {
                                actions.push(MenuAction::SetClockMhz((clk * 10.0).round() / 10.0));
                            }
                            ui.separator();
                            for &preset in CLOCK_PRESETS_MHZ {
                                let selected = (status.clock_mhz - preset).abs() < 0.05;
                                let btn = egui::Button::new(format!("{preset:.1} MHz"))
                                    .selected(selected);
                                if ui.add(btn).clicked() {
                                    actions.push(MenuAction::SetClockMhz(preset));
                                }
                            }
                        });
                        ui.separator();
                        if ui.button("Settings...").clicked() {
                            actions.push(MenuAction::OpenSettings);
                        }
                    });

                    Self::draw_fdd_menu(ui, 0, "FDD1 (A:)", &status.fdd[0], &mut actions);
                    Self::draw_fdd_menu(ui, 1, "FDD2 (B:)", &status.fdd[1], &mut actions);

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(self.status_text());
                    });
                });
            });

            if let Some(ref err) = status.last_error {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.colored_label(Color32::from_rgb(235, 95, 85), err);
                    if ui.small_button("Dismiss").clicked() {
                        actions.push(MenuAction::DismissError);
                    }
                });
            }
        });
        actions
    }

    pub fn draw_screen(&mut self, ui: &mut egui::Ui, allow_grab: bool) {
        let Some(texture) = self.screen_texture.as_ref() else {
            ui.centered_and_justified(|ui| {
                ui.label(WAITING_MESSAGE);
            });
            return;
        };

        let available = ui.available_size().max(Vec2::ZERO);
        if available.x <= 0.0 || available.y <= 0.0 {
            return;
        }
        let tex_size = texture.size_vec2().max(Vec2::splat(1.0));
        let scale = (available.x / tex_size.x).min(available.y / tex_size.y);
        let display_size = tex_size * scale;

        let image = egui::Image::new(texture)
            .fit_to_exact_size(display_size)
            .sense(egui::Sense::click());
        let painted = ui.centered_and_justified(|ui| ui.add(image));
        self.display_rect = Some(painted.inner.rect);
        if allow_grab && !self.grabbed && painted.inner.clicked_by(PointerButton::Primary) {
            self.set_grabbed(ui.ctx(), true);
        }
    }

    pub fn update_framebuffer(&mut self, ctx: &egui::Context, fb: FrameBuffer) {
        if fb.width == 0 || fb.height == 0 {
            return;
        }

        self.fb_width = fb.width;
        self.fb_height = fb.height;
        self.measure_fps();

        let size = [fb.width as usize, fb.height as usize];
        if self.screen_image.size != size {
            self.screen_image = ColorImage::filled(size, Color32::BLACK);
        }

        convert_argb_to_rgba(&fb, &mut self.screen_image.pixels);

        match &mut self.screen_texture {
            Some(texture) if texture.size() == size => {
                texture.set(self.screen_image.clone(), TextureOptions::NEAREST);
            }
            _ => {
                self.screen_texture = Some(ctx.load_texture(
                    SCREEN_TEXTURE_NAME,
                    self.screen_image.clone(),
                    TextureOptions::NEAREST,
                ));
            }
        }
    }

    pub fn collect_events(&mut self, ctx: &egui::Context) -> Vec<EmuInputEvent> {
        let timestamp_ms = self.ticks_ms();

        let mut raw_keys: Vec<(egui::Key, Option<egui::Key>, bool)> = Vec::new();
        let mut raw_buttons: Vec<(Pos2, PointerButton, bool, egui::Modifiers)> = Vec::new();
        let mut raw_motion = Vec2::ZERO;
        let mut pointer_delta = Vec2::ZERO;
        ctx.input(|i| {
            for event in &i.events {
                match event {
                    egui::Event::Key {
                        key,
                        physical_key,
                        pressed,
                        repeat,
                        ..
                    } => {
                        if *repeat {
                            continue;
                        }
                        raw_keys.push((*key, *physical_key, *pressed));
                    }
                    egui::Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers,
                    } => {
                        raw_buttons.push((*pos, *button, *pressed, *modifiers));
                    }
                    _ => {}
                }
            }
            if let Some(motion) = i.pointer.motion() {
                raw_motion = motion;
            }
            pointer_delta = i.pointer.delta();
        });

        let mut events = Vec::new();
        for (key, physical_key, pressed) in raw_keys {
            let debug_kind = match key {
                egui::Key::F11 => Some(EmuInputKind::Debug1),
                egui::Key::F12 => Some(EmuInputKind::Debug2),
                _ => None,
            };
            if let Some(kind) = debug_kind {
                events.push(Self::emu_event(kind, 0, pressed, timestamp_ms));
                continue;
            }

            let phys_key = physical_key.unwrap_or(key);
            let Some(make_code) = Self::translate_key_pc98(phys_key) else {
                continue;
            };
            let scan_code = if pressed { make_code } else { make_code | 0x80 };
            events.push(Self::emu_event(
                EmuInputKind::Key,
                scan_code,
                pressed,
                timestamp_ms,
            ));
        }

        for (_pos, button, pressed, modifiers) in raw_buttons {
            if self.grabbed {
                let ungrab = pressed
                    && ((button == PointerButton::Primary && modifiers.ctrl && modifiers.alt)
                        || button == PointerButton::Middle);
                if ungrab {
                    self.set_grabbed(ctx, false);
                    continue;
                }
                let kind = match button {
                    PointerButton::Primary => Some(EmuInputKind::MouseLeft),
                    PointerButton::Secondary => Some(EmuInputKind::MouseRight),
                    _ => None,
                };
                if let Some(kind) = kind {
                    events.push(Self::emu_event(kind, 0, pressed, timestamp_ms));
                }
            }
        }

        if self.grabbed {
            if let Some(rect) = self.display_rect {
                if rect.width() > 0.0 && rect.height() > 0.0 {
                    let delta = if raw_motion != Vec2::ZERO {
                        raw_motion
                    } else {
                        pointer_delta
                    };
                    let scale_x = self.fb_width.max(1) as f32 / rect.width();
                    let scale_y = self.fb_height.max(1) as f32 / rect.height();
                    let scaled_x = delta.x * scale_x * self.mouse_sensitivity;
                    let scaled_y = delta.y * scale_y * self.mouse_sensitivity;
                    let mut event =
                        Self::emu_event(EmuInputKind::MouseMove, 0, false, timestamp_ms);
                    event.x_rel = MOUSE_REL_MIN.max(scaled_x.min(MOUSE_REL_MAX)) as i32;
                    event.y_rel = MOUSE_REL_MIN.max(scaled_y.min(MOUSE_REL_MAX)) as i32;
                    events.push(event);
                }
            }
        }
        events
    }

    pub fn ticks_ms(&self) -> u64 {
        self.start_instant.elapsed().as_millis() as u64
    }

    pub fn release_grab(&mut self, ctx: &egui::Context) {
        if self.grabbed {
            self.set_grabbed(ctx, false);
        }
    }

    fn set_grabbed(&mut self, ctx: &egui::Context, grabbed: bool) {
        self.grabbed = grabbed;
        ctx.send_viewport_cmd(egui::ViewportCommand::CursorGrab(Self::grab_mode(grabbed)));
        ctx.send_viewport_cmd(egui::ViewportCommand::CursorVisible(!grabbed));
    }

    fn grab_mode(grabbed: bool) -> egui::CursorGrab {
        if !grabbed {
            return egui::CursorGrab::None;
        }
        if cfg!(target_os = "macos") {
            egui::CursorGrab::Locked
        } else {
            egui::CursorGrab::Confined
        }
    }

    fn measure_fps(&mut self) {
        let now_ms = self.ticks_ms();
        if self.last_frame_ms != 0 {
            let dt = now_ms.saturating_sub(self.last_frame_ms);
            self.frame_time_ms[self.frame_idx] = dt;
            self.frame_idx = (self.frame_idx + 1) % FPS_WINDOW;
            if self.frame_idx == 0 {
                let (total, count) =
                    self.frame_time_ms
                        .iter()
                        .copied()
                        .fold((0u64, 0u32), |(sum, n), t| {
                            if t != 0 {
                                (sum + t, n + 1)
                            } else {
                                (sum, n)
                            }
                        });
                let avg_ms = total as f64 / count.max(1) as f64;
                self.fps = Some(1000.0 / avg_ms.max(1.0));
            }
        }
        self.last_frame_ms = now_ms;
    }

    pub fn fps_text(&self) -> Option<String> {
        self.fps.map(|fps| format!("{fps:.2} FPS"))
    }

    /// Menu bar status text (mouse capture state only; FPS removed, size moved to window title bar).
    pub fn status_text(&self) -> &'static str {
        if self.grabbed {
            "mouse: captured (Ctrl+Alt / middle-click releases)"
        } else {
            "mouse: free (click screen to capture)"
        }
    }

    pub fn set_launcher_title(&mut self, ctx: &egui::Context, config_dirty: bool) {
        let prefix = if config_dirty {
            format!("{}*", self.base_title)
        } else {
            self.base_title.clone()
        };
        let title = format!("{prefix} - Settings");
        if title != self.last_title {
            self.last_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }

    pub fn update_title(&mut self, ctx: &egui::Context, config_dirty: bool) {
        let prefix = if config_dirty {
            format!("{}*", self.base_title)
        } else {
            self.base_title.clone()
        };
        let size = self.size_text();
        let title = match self.fps_text() {
            Some(fps_text) => format!("{prefix} - {size} - {fps_text}"),
            None => format!("{prefix} - {size}"),
        };
        if title != self.last_title {
            self.last_title = title.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }
    }

    pub fn grabbed(&self) -> bool {
        self.grabbed
    }

    pub fn set_mouse_sensitivity(&mut self, sensitivity: f32) {
        self.mouse_sensitivity = sensitivity;
    }

    fn size_text(&self) -> String {
        if self.fb_width > 0 && self.fb_height > 0 {
            format!("{}x{}", self.fb_width, self.fb_height)
        } else {
            "--x--".to_string()
        }
    }

    fn emu_event(
        kind: EmuInputKind,
        scan_code: u8,
        pressed: bool,
        timestamp_ms: u64,
    ) -> EmuInputEvent {
        EmuInputEvent {
            kind,
            timestamp_ms,
            fire_cycle: 0,
            scan_code,
            pressed,
            x_rel: 0,
            y_rel: 0,
        }
    }

    fn draw_fdd_menu(
        ui: &mut egui::Ui,
        drive: usize,
        label: &str,
        info: &FddDriveStatus,
        actions: &mut Vec<MenuAction>,
    ) {
        ui.menu_button(label, |ui| {
            let file_label = match info.path.as_ref() {
                Some(path) => {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("(unnamed)");
                    if info.dirty {
                        format!("{name} *")
                    } else {
                        name.to_string()
                    }
                }
                None if info.inserted => "(In-memory image)".to_string(),
                None => "(Empty)".to_string(),
            };
            let lbl = ui.add(egui::Label::new(egui::RichText::new(file_label).italics()));
            if let Some(ref path) = info.path {
                lbl.on_hover_text(path.display().to_string());
            }
            ui.separator();

            if ui.button("Open...").clicked() {
                actions.push(MenuAction::OpenFloppy(drive));
            }
            if ui
                .add_enabled(info.inserted, egui::Button::new("Eject"))
                .clicked()
            {
                actions.push(MenuAction::EjectFloppy(drive));
            }
            ui.separator();

            let mut wp = info.write_protected;
            let resp = ui.add_enabled(info.inserted, egui::Checkbox::new(&mut wp, "Write Protect"));
            if resp.changed() {
                actions.push(MenuAction::ToggleWriteProtect {
                    drive,
                    protected: wp,
                });
            }
        });
    }

    /// Translate host `egui::Key` to NEC PC-9801 make scan code (0x00..=0x74).
    /// Referenced from NP2 (`sdl2/sdlkbd.c`) and MAME (`nec/pc98_kbd.cpp`).
    fn translate_key_pc98(key: egui::Key) -> Option<u8> {
        Some(match key {
            egui::Key::Escape => 0x00,
            egui::Key::Num1 => 0x01,
            egui::Key::Num2 => 0x02,
            egui::Key::Num3 => 0x03,
            egui::Key::Num4 => 0x04,
            egui::Key::Num5 => 0x05,
            egui::Key::Num6 => 0x06,
            egui::Key::Num7 => 0x07,
            egui::Key::Num8 => 0x08,
            egui::Key::Num9 => 0x09,
            egui::Key::Num0 => 0x0A,
            egui::Key::Minus => 0x0B,
            egui::Key::Equals => 0x0C,
            egui::Key::Backslash => 0x0D,
            egui::Key::Backspace => 0x0E,
            egui::Key::Tab => 0x0F,
            egui::Key::Q => 0x10,
            egui::Key::W => 0x11,
            egui::Key::E => 0x12,
            egui::Key::R => 0x13,
            egui::Key::T => 0x14,
            egui::Key::Y => 0x15,
            egui::Key::U => 0x16,
            egui::Key::I => 0x17,
            egui::Key::O => 0x18,
            egui::Key::P => 0x19,
            egui::Key::Backtick => 0x1A,
            egui::Key::OpenBracket => 0x1B,
            egui::Key::Enter => 0x1C,
            egui::Key::A => 0x1D,
            egui::Key::S => 0x1E,
            egui::Key::D => 0x1F,
            egui::Key::F => 0x20,
            egui::Key::G => 0x21,
            egui::Key::H => 0x22,
            egui::Key::J => 0x23,
            egui::Key::K => 0x24,
            egui::Key::L => 0x25,
            egui::Key::Semicolon => 0x26,
            egui::Key::Quote | egui::Key::Colon => 0x27,
            egui::Key::CloseBracket => 0x28,
            egui::Key::Z => 0x29,
            egui::Key::X => 0x2A,
            egui::Key::C => 0x2B,
            egui::Key::V => 0x2C,
            egui::Key::B => 0x2D,
            egui::Key::N => 0x2E,
            egui::Key::M => 0x2F,
            egui::Key::Comma => 0x30,
            egui::Key::Period => 0x31,
            egui::Key::Slash => 0x32,
            egui::Key::Space => 0x34,
            egui::Key::PageDown => 0x36, // ROLL UP
            egui::Key::PageUp => 0x37,   // ROLL DOWN
            egui::Key::Insert => 0x38,   // INS
            egui::Key::Delete => 0x39,   // DEL
            egui::Key::ArrowUp => 0x3A,
            egui::Key::ArrowLeft => 0x3B,
            egui::Key::ArrowRight => 0x3C,
            egui::Key::ArrowDown => 0x3D,
            egui::Key::Home => 0x3E,        // HOME / CLR
            egui::Key::End => 0x3F,         // HELP
            egui::Key::Plus => 0x49,        // Tenkey '+'
            egui::Key::Pause => 0x60,       // STOP
            egui::Key::PrintScreen => 0x61, // COPY
            egui::Key::F1 => 0x62,
            egui::Key::F2 => 0x63,
            egui::Key::F3 => 0x64,
            egui::Key::F4 => 0x65,
            egui::Key::F5 => 0x66,
            egui::Key::F6 => 0x67,
            egui::Key::F7 => 0x68,
            egui::Key::F8 => 0x69,
            egui::Key::F9 => 0x6A,
            egui::Key::F10 => 0x6B,
            egui::Key::ShiftLeft | egui::Key::ShiftRight => 0x70,
            egui::Key::CapsLock => 0x71,
            egui::Key::ScrollLock => 0x72, // KANA lock
            egui::Key::AltLeft | egui::Key::AltRight => 0x73, // GRPH
            egui::Key::ControlLeft | egui::Key::ControlRight => 0x74, // CTRL
            _ => return None,
        })
    }
}
