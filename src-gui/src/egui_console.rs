// SPDX-License-Identifier: GPL-2.0-or-later

use eframe::egui::{
    self, Color32, ColorImage, PointerButton, Pos2, Rect, TextureHandle, TextureOptions, Vec2,
};
use qutebee_core::sync_state::{EmuInputEvent, EmuInputKind, FrameBuffer};
use std::time::Instant;

const TOP_BAR_ID: &str = "top_bar";
const SCREEN_TEXTURE_NAME: &str = "emu_screen";
const WAITING_MESSAGE: &str = "Waiting for video signal...";
const BASE_TITLE: &str = "QuteBee";
const FPS_WINDOW: usize = 30;
const MOUSE_REL_MIN: f32 = -128.0;
const MOUSE_REL_MAX: f32 = 127.0;
const DEFAULT_MOUSE_SENSITIVITY: f32 = 0.55;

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
    pc98_mode: bool,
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
            pc98_mode: false,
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

    pub fn draw_top_bar(&self, ui: &mut egui::Ui) {
        egui::Panel::top(TOP_BAR_ID).show(ui, |ui| {
            ui.add_enabled_ui(!self.grabbed(), |ui| {
                ui.horizontal(|ui| {
                    ui.label(&self.base_title);
                    // Future controls slot (P5/P9): FDD image selector, reset, volume, etc.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(self.status_text());
                    });
                });
            });
        });
    }

    pub fn draw_screen(&mut self, ui: &mut egui::Ui) {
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

        let image = egui::Image::new(texture).fit_to_exact_size(display_size);
        let painted = ui.centered_and_justified(|ui| ui.add(image));
        self.display_rect = Some(painted.inner.rect);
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

        let mut close_requested = false;
        let mut raw_keys: Vec<(egui::Key, Option<egui::Key>, bool)> = Vec::new();
        let mut raw_buttons: Vec<(Pos2, PointerButton, bool, egui::Modifiers)> = Vec::new();
        let mut raw_motion = Vec2::ZERO;
        let mut pointer_delta = Vec2::ZERO;
        ctx.input(|i| {
            close_requested = i.viewport().close_requested();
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
        if close_requested {
            if self.grabbed {
                self.set_grabbed(ctx, false);
            }
            events.push(Self::emu_event(EmuInputKind::Quit, 0, false, timestamp_ms));
        }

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
            let make_code = if self.pc98_mode {
                Self::translate_key_pc98(phys_key)
            } else {
                Self::translate_key(phys_key)
            };
            let Some(make_code) = make_code else {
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

        for (pos, button, pressed, modifiers) in raw_buttons {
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
            } else if button == PointerButton::Primary
                && pressed
                && self.display_rect.is_some_and(|rect| rect.contains(pos))
            {
                self.set_grabbed(ctx, true);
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

    pub fn status_text(&self) -> String {
        let size = if self.fb_width > 0 && self.fb_height > 0 {
            format!("{}x{}", self.fb_width, self.fb_height)
        } else {
            "--x--".to_string()
        };
        let fps = self.fps_text().unwrap_or_else(|| "--".to_string());
        format!(
            "{size} | {fps} | grab: {}",
            if self.grabbed { "on" } else { "off" }
        )
    }

    pub fn update_title(&mut self, ctx: &egui::Context) {
        let Some(fps_text) = self.fps_text() else {
            return;
        };
        let title = format!("{} - {}", self.base_title, fps_text);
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

    pub fn set_pc98_mode(&mut self, enabled: bool) {
        self.pc98_mode = enabled;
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

    #[allow(dead_code)]
    fn collect_modifier_changes(
        events: &mut Vec<EmuInputEvent>,
        timestamp_ms: u64,
        prev: &mut egui::Modifiers,
        current: egui::Modifiers,
    ) {
        // LCtrl = 0x1D, LShift = 0x2A, LAlt = 0x38 (src-sdl L472-571).
        const CHECKS: [(&str, u8); 3] = [("ctrl", 0x1D), ("shift", 0x2A), ("alt", 0x38)];
        let was_now = [prev.ctrl, prev.shift, prev.alt];
        let cur_now = [current.ctrl, current.shift, current.alt];
        for ((_, code), (was, now)) in CHECKS.iter().zip(was_now.iter().zip(cur_now.iter())) {
            if was == now {
                continue;
            }
            let scan_code = if *now { *code } else { *code | 0x80 };
            events.push(Self::emu_event(
                EmuInputKind::Key,
                scan_code,
                *now,
                timestamp_ms,
            ));
        }
        *prev = current;
    }

    fn translate_key(key: egui::Key) -> Option<u8> {
        Some(match key {
            egui::Key::Escape => 0x01,
            egui::Key::Num1 => 0x02,
            egui::Key::Num2 => 0x03,
            egui::Key::Num3 => 0x04,
            egui::Key::Num4 => 0x05,
            egui::Key::Num5 => 0x06,
            egui::Key::Num6 => 0x07,
            egui::Key::Num7 => 0x08,
            egui::Key::Num8 => 0x09,
            egui::Key::Num9 => 0x0A,
            egui::Key::Num0 => 0x0B,
            egui::Key::Minus => 0x0C,
            egui::Key::Equals => 0x0D,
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
            egui::Key::OpenBracket => 0x1A,
            egui::Key::CloseBracket => 0x1B,
            egui::Key::Enter => 0x1C,
            egui::Key::ControlLeft | egui::Key::ControlRight => 0x1D,
            egui::Key::A => 0x1E,
            egui::Key::S => 0x1F,
            egui::Key::D => 0x20,
            egui::Key::F => 0x21,
            egui::Key::G => 0x22,
            egui::Key::H => 0x23,
            egui::Key::J => 0x24,
            egui::Key::K => 0x25,
            egui::Key::L => 0x26,
            egui::Key::Semicolon => 0x27,
            egui::Key::Quote => 0x28,
            egui::Key::Backtick => 0x29,
            egui::Key::ShiftLeft => 0x2A,
            egui::Key::Backslash => 0x2B,
            egui::Key::Z => 0x2C,
            egui::Key::X => 0x2D,
            egui::Key::C => 0x2E,
            egui::Key::V => 0x2F,
            egui::Key::B => 0x30,
            egui::Key::N => 0x31,
            egui::Key::M => 0x32,
            egui::Key::Comma => 0x33,
            egui::Key::Period => 0x34,
            egui::Key::Slash => 0x35,
            egui::Key::ShiftRight => 0x36,
            egui::Key::AltLeft | egui::Key::AltRight => 0x38,
            egui::Key::Space => 0x39,
            egui::Key::CapsLock => 0x3A,
            egui::Key::F1 => 0x3B,
            egui::Key::F2 => 0x3C,
            egui::Key::F3 => 0x3D,
            egui::Key::F4 => 0x3E,
            egui::Key::F5 => 0x3F,
            egui::Key::F6 => 0x40,
            egui::Key::F7 => 0x41,
            egui::Key::F8 => 0x42,
            egui::Key::F9 => 0x43,
            egui::Key::F10 => 0x44,
            egui::Key::NumLock => 0x45,
            egui::Key::ScrollLock => 0x46,
            egui::Key::Home => 0x47,
            egui::Key::ArrowUp => 0x48,
            egui::Key::PageUp => 0x49,
            egui::Key::ArrowLeft => 0x4B,
            egui::Key::ArrowRight => 0x4D,
            egui::Key::Plus => 0x4E,
            egui::Key::End => 0x4F,
            egui::Key::ArrowDown => 0x50,
            egui::Key::PageDown => 0x51,
            egui::Key::Insert => 0x52,
            egui::Key::Delete => 0x53,
            _ => return None,
        })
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
